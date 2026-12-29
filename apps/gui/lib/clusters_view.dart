import 'dart:math' as math;

import 'package:core_bridge/core_bridge.dart';
import 'package:design_system/design_system.dart';
import 'package:flutter/gestures.dart';
import 'package:material_ui/material_ui.dart';

import 'atlas_lineage.dart';

sealed class ClustersSelection {
  const ClustersSelection();
}

final class SelectedArea extends ClustersSelection {
  const SelectedArea(this.tag);

  final String tag;

  @override
  bool operator ==(Object other) => other is SelectedArea && other.tag == tag;

  @override
  int get hashCode => Object.hash(SelectedArea, tag);
}

final class SelectedPlume extends ClustersSelection {
  const SelectedPlume(this.name);

  final String name;

  @override
  bool operator ==(Object other) =>
      other is SelectedPlume && other.name == name;

  @override
  int get hashCode => Object.hash(SelectedPlume, name);
}

int plumeCountOf(AreaDto area) => area.plumes?.length ?? area.items;

double hubRadiusForItems(int items) {
  final root = math.sqrt(items.clamp(0, 1000000));
  return 16.0 + 28.0 * (root / (root + 4.0));
}

double linkStrokeWidthForShared(int shared) =>
    (1.0 + 0.9 * shared).clamp(1.9, 12.0);

class ClusterHub {
  const ClusterHub({
    required this.area,
    required this.colorIndex,
    required this.center,
    required this.radius,
  });

  final AreaDto area;
  final int colorIndex;
  final Offset center;
  final double radius;

  double get haloRadius => radius + 9.0;
  bool get isWaiting => area.waiting > 0;
  bool get hasNoPlumes => area.plumes != null && area.plumes!.isEmpty;
  bool get labelInside => radius >= 30.0;
}

class ClusterLink {
  const ClusterLink({
    required this.link,
    required this.start,
    required this.control,
    required this.end,
    required this.strokeWidth,
  });

  final AreaLinkDto link;
  final Offset start;
  final Offset control;
  final Offset end;
  final double strokeWidth;
}

class PlumeTether {
  const PlumeTether({
    required this.areaTag,
    required this.colorIndex,
    required this.start,
    required this.control,
    required this.end,
  });

  final String areaTag;
  final int colorIndex;
  final Offset start;
  final Offset control;
  final Offset end;
}

class ClusterPlume {
  const ClusterPlume({
    required this.name,
    required this.center,
    required this.primaryColorIndex,
    required this.areaTags,
    required this.tethers,
  });

  final String name;
  final Offset center;
  final int primaryColorIndex;
  final List<String> areaTags;
  final List<PlumeTether> tethers;
}

class ClustersLayout {
  const ClustersLayout({
    required this.hubs,
    required this.links,
    required this.plumes,
    required this.plumesKnown,
  });

  static const double worldWidth = 1000.0;
  static const double worldHeight = 700.0;
  static const double _goldenAngle = 2.399963229728653;

  final List<ClusterHub> hubs;
  final List<ClusterLink> links;
  final List<ClusterPlume> plumes;
  final bool plumesKnown;

  factory ClustersLayout.compute(ClustersDto clusters) {
    final sortedAreas = List<AreaDto>.of(clusters.areas)
      ..sort((first, second) {
        final byItems = plumeCountOf(second).compareTo(plumeCountOf(first));
        if (byItems != 0) {
          return byItems;
        }
        return first.tag.compareTo(second.tag);
      });

    final count = sortedAreas.length;
    final radii = [
      for (final area in sortedAreas) hubRadiusForItems(plumeCountOf(area)),
    ];
    final positions = _initialHubPositions(count);

    final indexByTag = <String, int>{
      for (var i = 0; i < count; i++) sortedAreas[i].tag: i,
    };

    if (count >= 3) {
      _relaxHubPositions(positions, radii, clusters.links, indexByTag);
      _stretchHubPositions(positions);
    }

    final hubs = <ClusterHub>[
      for (var i = 0; i < count; i++)
        ClusterHub(
          area: sortedAreas[i],
          colorIndex: i,
          center: positions[i],
          radius: radii[i],
        ),
    ];

    final hubByTag = <String, ClusterHub>{
      for (final hub in hubs) hub.area.tag: hub,
    };

    final links = <ClusterLink>[];
    for (final link in clusters.links) {
      final first = hubByTag[link.first];
      final second = hubByTag[link.second];
      if (first == null || second == null) {
        continue;
      }
      final control = _curveControl(first.center, second.center, 0.12);
      links.add(
        ClusterLink(
          link: link,
          start: first.center,
          control: control,
          end: second.center,
          strokeWidth: linkStrokeWidthForShared(link.shared),
        ),
      );
    }

    final plumesKnown = sortedAreas.any((area) => area.plumes != null);
    final plumes = plumesKnown
        ? _layoutPlumes(hubs, hubByTag)
        : const <ClusterPlume>[];

    return ClustersLayout(
      hubs: hubs,
      links: links,
      plumes: plumes,
      plumesKnown: plumesKnown,
    );
  }

  ClusterHub? hubForTag(String tag) {
    for (final hub in hubs) {
      if (hub.area.tag == tag) {
        return hub;
      }
    }
    return null;
  }

  ClusterPlume? plumeForName(String name) {
    for (final plume in plumes) {
      if (plume.name == name) {
        return plume;
      }
    }
    return null;
  }

  static List<Offset> _initialHubPositions(int count) {
    if (count == 0) {
      return [];
    }
    if (count == 1) {
      return [const Offset(500.0, 350.0)];
    }
    if (count == 2) {
      return [const Offset(365.0, 335.0), const Offset(635.0, 365.0)];
    }
    final positions = <Offset>[const Offset(460.0, 340.0)];
    for (var i = 1; i < count; i++) {
      final angle = (i - 1) * _goldenAngle - 0.55;
      final spread = math.sqrt(i / (count - 1));
      final x = 500.0 + 340.0 * spread * math.cos(angle);
      final y = 350.0 + 225.0 * spread * math.sin(angle);
      positions.add(Offset(x.clamp(115.0, 885.0), y.clamp(105.0, 585.0)));
    }
    return positions;
  }

  static void _relaxHubPositions(
    List<Offset> positions,
    List<double> radii,
    List<AreaLinkDto> links,
    Map<String, int> indexByTag,
  ) {
    final count = positions.length;
    final padding = count <= 10
        ? 125.0
        : (125.0 * 10.0 / count).clamp(60.0, 125.0);
    for (var step = 0; step < 60; step++) {
      final dx = List<double>.filled(count, 0.0);
      final dy = List<double>.filled(count, 0.0);

      for (var i = 0; i < count; i++) {
        for (var j = i + 1; j < count; j++) {
          var vx = positions[j].dx - positions[i].dx;
          var vy = positions[j].dy - positions[i].dy;
          var dist = math.sqrt(vx * vx + vy * vy);
          if (dist < 1.0) {
            vx = 1.0;
            vy = 0.5;
            dist = math.sqrt(vx * vx + vy * vy);
          }
          final minDist = radii[i] + radii[j] + padding;
          if (dist < minDist) {
            final push = (minDist - dist) * 0.28;
            final ux = vx / dist;
            final uy = vy / dist;
            dx[i] -= ux * push;
            dy[i] -= uy * push;
            dx[j] += ux * push;
            dy[j] += uy * push;
          }
        }
      }

      for (final link in links) {
        final i = indexByTag[link.first];
        final j = indexByTag[link.second];
        if (i == null || j == null || i == j) {
          continue;
        }
        final vx = positions[j].dx - positions[i].dx;
        final vy = positions[j].dy - positions[i].dy;
        final dist = math.sqrt(vx * vx + vy * vy);
        if (dist < 1.0) {
          continue;
        }
        final ideal =
            radii[i] + radii[j] + (180.0 - math.min(link.shared, 6) * 10.0);
        final pull =
            (dist - ideal) * 0.035 * (1.0 + math.sqrt(link.shared) * 0.35);
        final ux = vx / dist;
        final uy = vy / dist;
        dx[i] += ux * pull;
        dy[i] += uy * pull;
        dx[j] -= ux * pull;
        dy[j] -= uy * pull;
      }

      for (var i = 0; i < count; i++) {
        dx[i] += (500.0 - positions[i].dx) * 0.015;
        dy[i] += (350.0 - positions[i].dy) * 0.015;
        final nextX = (positions[i].dx + dx[i].clamp(-28.0, 28.0)).clamp(
          115.0,
          885.0,
        );
        final nextY = (positions[i].dy + dy[i].clamp(-28.0, 28.0)).clamp(
          105.0,
          585.0,
        );
        positions[i] = Offset(nextX, nextY);
      }
    }
  }

  static void _stretchHubPositions(List<Offset> positions) {
    const left = 120.0;
    const right = 880.0;
    const top = 100.0;
    const bottom = 600.0;
    final xs = positions.map((one) => one.dx);
    final ys = positions.map((one) => one.dy);
    final minX = xs.reduce(math.min);
    final maxX = xs.reduce(math.max);
    final minY = ys.reduce(math.min);
    final maxY = ys.reduce(math.max);
    for (var i = 0; i < positions.length; i++) {
      final x = maxX - minX < 1
          ? 500.0
          : left + (positions[i].dx - minX) / (maxX - minX) * (right - left);
      final y = maxY - minY < 1
          ? 350.0
          : top + (positions[i].dy - minY) / (maxY - minY) * (bottom - top);
      positions[i] = Offset(x, y);
    }
  }

  static Offset _curveControl(Offset start, Offset end, double bend) {
    final mid = Offset((start.dx + end.dx) / 2.0, (start.dy + end.dy) / 2.0);
    final vx = end.dx - start.dx;
    final vy = end.dy - start.dy;
    final perp = Offset(-vy * bend, vx * bend);
    return mid + perp;
  }

  static List<ClusterPlume> _layoutPlumes(
    List<ClusterHub> hubs,
    Map<String, ClusterHub> hubByTag,
  ) {
    final areasByPlume = <String, List<String>>{};
    for (final hub in hubs) {
      final names = hub.area.plumes;
      if (names == null) {
        continue;
      }
      for (final name in names) {
        areasByPlume.putIfAbsent(name, () => <String>[]).add(hub.area.tag);
      }
    }

    final singleByArea = <String, List<String>>{};
    final sharedByGroup = <String, List<String>>{};
    final sortedNames = areasByPlume.keys.toList()..sort();
    for (final name in sortedNames) {
      final tags = areasByPlume[name]!;
      if (tags.length == 1) {
        singleByArea.putIfAbsent(tags.first, () => <String>[]).add(name);
      } else {
        final key = tags.join('\u0000');
        sharedByGroup.putIfAbsent(key, () => <String>[]).add(name);
      }
    }

    final placed = <ClusterPlume>[];

    for (final hub in hubs) {
      final names = singleByArea[hub.area.tag] ?? const <String>[];
      for (var i = 0; i < names.length; i++) {
        final name = names[i];
        final angle = i * _goldenAngle + hub.colorIndex * 0.7;
        final orbit = hub.radius + 17.0 + 6.5 * math.sqrt(i);
        final rawX = hub.center.dx + orbit * math.cos(angle);
        final rawY = hub.center.dy + orbit * math.sin(angle);
        final center = Offset(rawX.clamp(28.0, 972.0), rawY.clamp(28.0, 672.0));
        placed.add(
          ClusterPlume(
            name: name,
            center: center,
            primaryColorIndex: hub.colorIndex,
            areaTags: [hub.area.tag],
            tethers: [
              PlumeTether(
                areaTag: hub.area.tag,
                colorIndex: hub.colorIndex,
                start: center,
                control: _curveControl(center, hub.center, 0.14),
                end: hub.center,
              ),
            ],
          ),
        );
      }
    }

    final sharedKeys = sharedByGroup.keys.toList()..sort();
    for (final key in sharedKeys) {
      final names = sharedByGroup[key]!;
      final tags = areasByPlume[names.first]!;
      final memberHubs = [
        for (final tag in tags)
          if (hubByTag[tag] != null) hubByTag[tag]!,
      ];
      if (memberHubs.isEmpty) {
        continue;
      }
      var sumX = 0.0;
      var sumY = 0.0;
      for (final hub in memberHubs) {
        sumX += hub.center.dx;
        sumY += hub.center.dy;
      }
      final centroid = Offset(
        sumX / memberHubs.length,
        sumY / memberHubs.length,
      );
      final primary = memberHubs.first;
      for (var i = 0; i < names.length; i++) {
        final name = names[i];
        final offsetRadius = names.length == 1 ? 0.0 : 9.0 + 6.0 * math.sqrt(i);
        final angle = i * _goldenAngle + 0.4;
        var rawX = centroid.dx + offsetRadius * math.cos(angle);
        var rawY = centroid.dy + offsetRadius * math.sin(angle);
        for (final other in hubs) {
          final dx = rawX - other.center.dx;
          final dy = rawY - other.center.dy;
          final dist = math.sqrt(dx * dx + dy * dy);
          final clear = other.haloRadius + 10.0;
          if (dist < clear) {
            final pushAngle = dist < 0.01 ? angle : math.atan2(dy, dx);
            rawX = other.center.dx + clear * math.cos(pushAngle);
            rawY = other.center.dy + clear * math.sin(pushAngle);
          }
        }
        final center = Offset(rawX.clamp(28.0, 972.0), rawY.clamp(28.0, 672.0));
        placed.add(
          ClusterPlume(
            name: name,
            center: center,
            primaryColorIndex: primary.colorIndex,
            areaTags: tags,
            tethers: [
              for (final hub in memberHubs)
                PlumeTether(
                  areaTag: hub.area.tag,
                  colorIndex: hub.colorIndex,
                  start: center,
                  control: _curveControl(center, hub.center, 0.14),
                  end: hub.center,
                ),
            ],
          ),
        );
      }
    }

    return placed;
  }
}

class ClustersViewport {
  const ClustersViewport({
    required this.size,
    required this.zoom,
    required this.pan,
  });

  final Size size;
  final double zoom;
  final Offset pan;

  double get scale {
    if (size.width <= 0 || size.height <= 0) {
      return 1.0;
    }
    final base = math.min(
      size.width / ClustersLayout.worldWidth,
      size.height / ClustersLayout.worldHeight,
    );
    return base * zoom;
  }

  Offset worldToScreen(Offset world) {
    final factor = scale;
    return Offset(
      (world.dx - ClustersLayout.worldWidth / 2.0) * factor +
          size.width / 2.0 +
          pan.dx,
      (world.dy - ClustersLayout.worldHeight / 2.0) * factor +
          size.height / 2.0 +
          pan.dy,
    );
  }

  Offset screenToWorld(Offset screen) {
    final factor = scale;
    if (factor == 0) {
      return const Offset(
        ClustersLayout.worldWidth / 2.0,
        ClustersLayout.worldHeight / 2.0,
      );
    }
    return Offset(
      (screen.dx - size.width / 2.0 - pan.dx) / factor +
          ClustersLayout.worldWidth / 2.0,
      (screen.dy - size.height / 2.0 - pan.dy) / factor +
          ClustersLayout.worldHeight / 2.0,
    );
  }

  ClustersSelection? hitTest(Offset screenPosition, ClustersLayout layout) {
    final world = screenToWorld(screenPosition);
    final plumeReach = math.max(12.0, 14.0 / zoom);
    ClusterPlume? nearestPlume;
    var bestPlumeDistance = plumeReach;
    for (final plume in layout.plumes) {
      final distance = (plume.center - world).distance;
      if (distance <= bestPlumeDistance) {
        bestPlumeDistance = distance;
        nearestPlume = plume;
      }
    }
    if (nearestPlume != null) {
      return SelectedPlume(nearestPlume.name);
    }

    ClusterHub? nearestHub;
    var bestHubDistance = double.infinity;
    for (final hub in layout.hubs) {
      final distance = (hub.center - world).distance;
      if (distance <= hub.haloRadius + 4.0 && distance < bestHubDistance) {
        bestHubDistance = distance;
        nearestHub = hub;
      }
    }
    if (nearestHub != null) {
      return SelectedArea(nearestHub.area.tag);
    }
    return null;
  }
}

class ClustersCanvas extends StatefulWidget {
  const ClustersCanvas({
    super.key,
    required this.layout,
    required this.selection,
    required this.onSelect,
  });

  final ClustersLayout layout;
  final ClustersSelection? selection;
  final ValueChanged<ClustersSelection?> onSelect;

  @override
  State<ClustersCanvas> createState() => _ClustersCanvasState();
}

class _ClustersCanvasState extends State<ClustersCanvas> {
  static const double _minZoom = 0.5;
  static const double _maxZoom = 3.0;

  double _zoom = 1.0;
  Offset _pan = Offset.zero;
  bool _hoveringTarget = false;

  void _zoomBy(double factor) {
    setState(() {
      _zoom = (_zoom * factor).clamp(_minZoom, _maxZoom);
    });
  }

  void _fitGraph() {
    setState(() {
      _zoom = 1.0;
      _pan = Offset.zero;
    });
  }

  void _handleTap(Offset position, Size size) {
    final viewport = ClustersViewport(size: size, zoom: _zoom, pan: _pan);
    widget.onSelect(viewport.hitTest(position, widget.layout));
  }

  void _handleHover(Offset position, Size size) {
    final viewport = ClustersViewport(size: size, zoom: _zoom, pan: _pan);
    final hovering = viewport.hitTest(position, widget.layout) != null;
    if (hovering != _hoveringTarget) {
      setState(() => _hoveringTarget = hovering);
    }
  }

  String _canvasDescription() {
    final areas = _counted(widget.layout.hubs.length, 'area', 'areas');
    if (!widget.layout.plumesKnown) {
      return 'Atlas clusters: $areas, plume presence unavailable';
    }
    final plumes = _counted(widget.layout.plumes.length, 'plume', 'plumes');
    return 'Atlas clusters: $plumes across $areas';
  }

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        Expanded(
          child: LayoutBuilder(
            builder: (context, constraints) {
              final size = constraints.biggest;
              final viewport = ClustersViewport(
                size: size,
                zoom: _zoom,
                pan: _pan,
              );
              return Stack(
                children: [
                  Positioned.fill(
                    child: Semantics(
                      label: _canvasDescription(),
                      image: true,
                      child: Listener(
                        onPointerSignal: (event) {
                          if (event is PointerScrollEvent) {
                            final delta = event.scrollDelta.dy;
                            if (delta < 0) {
                              _zoomBy(1.15);
                            } else if (delta > 0) {
                              _zoomBy(1 / 1.15);
                            }
                          }
                        },
                        child: MouseRegion(
                          cursor: _hoveringTarget
                              ? SystemMouseCursors.click
                              : SystemMouseCursors.basic,
                          onHover: (event) =>
                              _handleHover(event.localPosition, size),
                          onExit: (_) {
                            if (_hoveringTarget) {
                              setState(() => _hoveringTarget = false);
                            }
                          },
                          child: GestureDetector(
                            key: const Key('atlas-clusters-canvas'),
                            behavior: HitTestBehavior.opaque,
                            onTapUp: (details) =>
                                _handleTap(details.localPosition, size),
                            onPanUpdate: (details) {
                              setState(() {
                                _pan = _pan + details.delta;
                              });
                            },
                            child: ClipRect(
                              child: CustomPaint(
                                size: size,
                                painter: _ClustersPainter(
                                  layout: widget.layout,
                                  viewport: viewport,
                                  colors: colors,
                                  selection: widget.selection,
                                  family: TextStyle(
                                    fontFamily: DefaultTextStyle.of(context)
                                        .style
                                        .fontFamily,
                                  ),
                                ),
                              ),
                            ),
                          ),
                        ),
                      ),
                    ),
                  ),
                  Positioned(
                    right: 0,
                    bottom: 0,
                    child: AtlasZoomControls(
                      onZoomIn: () => _zoomBy(1.25),
                      onZoomOut: () => _zoomBy(1 / 1.25),
                      onFit: _fitGraph,
                    ),
                  ),
                ],
              );
            },
          ),
        ),
        const SizedBox(height: AtlasSpacing.graphGap),
        _ClustersLegend(colors: colors),
      ],
    );
  }
}

class _ClustersPainter extends CustomPainter {
  const _ClustersPainter({
    required this.layout,
    required this.viewport,
    required this.colors,
    required this.selection,
    required this.family,
  });

  final ClustersLayout layout;
  final ClustersViewport viewport;
  final PlumageColors colors;
  final ClustersSelection? selection;
  final TextStyle family;

  @override
  void paint(Canvas canvas, Size size) {
    final factor = viewport.scale;
    final selectedAreaTag = switch (selection) {
      SelectedArea(:final tag) => tag,
      SelectedPlume() || null => null,
    };
    final selectedPlumeName = switch (selection) {
      SelectedPlume(:final name) => name,
      SelectedArea() || null => null,
    };

    final linkPaint = Paint()
      ..color = colors.edge
      ..style = PaintingStyle.stroke
      ..strokeCap = StrokeCap.round;

    for (final link in layout.links) {
      final start = viewport.worldToScreen(link.start);
      final control = viewport.worldToScreen(link.control);
      final end = viewport.worldToScreen(link.end);
      final path = Path()
        ..moveTo(start.dx, start.dy)
        ..quadraticBezierTo(control.dx, control.dy, end.dx, end.dy);
      linkPaint.strokeWidth = math.max(1.2, link.strokeWidth * factor);
      canvas.drawPath(path, linkPaint);
    }

    final tetherPaint = Paint()
      ..style = PaintingStyle.stroke
      ..strokeCap = StrokeCap.round
      ..strokeWidth = math.max(0.7, 0.8 * factor);

    for (final plume in layout.plumes) {
      for (final tether in plume.tethers) {
        tetherPaint.color = colors
            .areaColor(tether.colorIndex)
            .withValues(alpha: 0.32);
        final start = viewport.worldToScreen(tether.start);
        final control = viewport.worldToScreen(tether.control);
        final end = viewport.worldToScreen(tether.end);
        final path = Path()
          ..moveTo(start.dx, start.dy)
          ..quadraticBezierTo(control.dx, control.dy, end.dx, end.dy);
        canvas.drawPath(path, tetherPaint);
      }
    }

    ClusterPlume? highlightedPlume;
    final plumeFill = Paint()..style = PaintingStyle.fill;
    for (final plume in layout.plumes) {
      if (plume.name == selectedPlumeName) {
        highlightedPlume = plume;
        continue;
      }
      final center = viewport.worldToScreen(plume.center);
      plumeFill.color = colors.areaColor(plume.primaryColorIndex);
      canvas.drawCircle(center, math.max(2.6, 3.6 * factor), plumeFill);
    }

    if (highlightedPlume != null) {
      final activeTether = Paint()
        ..color = colors.text
        ..style = PaintingStyle.stroke
        ..strokeCap = StrokeCap.round
        ..strokeWidth = math.max(1.6, 2.0 * factor);
      for (final tether in highlightedPlume.tethers) {
        final start = viewport.worldToScreen(tether.start);
        final control = viewport.worldToScreen(tether.control);
        final end = viewport.worldToScreen(tether.end);
        final path = Path()
          ..moveTo(start.dx, start.dy)
          ..quadraticBezierTo(control.dx, control.dy, end.dx, end.dy);
        canvas.drawPath(path, activeTether);
      }
    }

    for (final hub in layout.hubs) {
      _paintHub(canvas, hub, factor, hub.area.tag == selectedAreaTag);
    }

    if (highlightedPlume != null) {
      _paintSelectedPlume(canvas, size, highlightedPlume, factor);
    }
  }

  void _paintHub(Canvas canvas, ClusterHub hub, double factor, bool selected) {
    final center = viewport.worldToScreen(hub.center);
    final radius = hub.radius * factor;
    final haloRadius = hub.haloRadius * factor;
    final areaColor = colors.areaColor(hub.colorIndex);
    final ringColor = hub.isWaiting ? colors.attention : areaColor;

    if (!hub.hasNoPlumes || hub.isWaiting) {
      final haloPaint = Paint()
        ..color = ringColor.withValues(alpha: selected ? 0.22 : 0.12)
        ..style = PaintingStyle.fill;
      canvas.drawCircle(center, haloRadius, haloPaint);
    }

    final fillPaint = Paint()
      ..color = hub.hasNoPlumes && !hub.isWaiting
          ? colors.canvas
          : Color.lerp(colors.canvas, areaColor, 0.22)!
      ..style = PaintingStyle.fill;
    canvas.drawCircle(center, radius, fillPaint);

    if (hub.hasNoPlumes && !hub.isWaiting) {
      _drawDashedCircle(
        canvas,
        center,
        radius,
        Paint()
          ..color = colors.textMuted
          ..style = PaintingStyle.stroke
          ..strokeWidth = math.max(1.2, 1.5 * factor),
        dashLength: math.max(3.0, 4.0 * factor),
        gapLength: math.max(3.0, 4.0 * factor),
      );
    } else {
      final strokePaint = Paint()
        ..color = ringColor
        ..style = PaintingStyle.stroke
        ..strokeWidth = math.max(1.5, 2.0 * factor);
      canvas.drawCircle(center, radius, strokePaint);
    }

    if (selected) {
      final focusRing = Paint()
        ..color = colors.text
        ..style = PaintingStyle.stroke
        ..strokeWidth = math.max(1.6, 2.0 * factor);
      canvas.drawCircle(
        center,
        radius + math.max(3.0, 4.0 * factor),
        focusRing,
      );
    }

    final textScale = factor.clamp(0.75, 1.35);
    if (hub.labelInside) {
      final tagFontSize = (hub.radius >= 33.0 ? 14.5 : 12.5) * textScale;
      _drawCenteredText(
        canvas,
        hub.area.tag,
        Offset(center.dx, center.dy - 6.0 * textScale),
        TextStyle(
          color: colors.text,
          fontSize: tagFontSize,
          fontWeight: FontWeight.w600,
        ),
        maxWidth: radius * 2.6,
      );
      if (!hub.hasNoPlumes) {
        _drawCenteredText(
          canvas,
          '${plumeCountOf(hub.area)}',
          Offset(center.dx, center.dy + 9.5 * textScale),
          TextStyle(color: colors.text2, fontSize: 11.5 * textScale),
        );
      }
      if (hub.hasNoPlumes) {
        _drawCenteredText(
          canvas,
          'no plumes',
          Offset(center.dx, center.dy + radius + 12.0 * textScale),
          TextStyle(color: colors.textMuted, fontSize: 11.0 * textScale),
        );
      }
    } else {
      if (!hub.hasNoPlumes) {
        _drawCenteredText(
          canvas,
          '${plumeCountOf(hub.area)}',
          center,
          TextStyle(
            color: colors.text,
            fontSize: 11.5 * textScale,
            fontWeight: FontWeight.w600,
          ),
        );
      }
      final labelY = center.dy + haloRadius + 10.0 * textScale;
      _drawCenteredText(
        canvas,
        hub.area.tag,
        Offset(center.dx, labelY),
        TextStyle(
          color: colors.text2,
          fontSize: 12.5 * textScale,
          fontWeight: FontWeight.w600,
        ),
      );
      if (hub.hasNoPlumes) {
        _drawCenteredText(
          canvas,
          'no plumes',
          Offset(center.dx, labelY + 14.5 * textScale),
          TextStyle(color: colors.textMuted, fontSize: 11.0 * textScale),
        );
      }
    }
  }

  void _paintSelectedPlume(
    Canvas canvas,
    Size size,
    ClusterPlume plume,
    double factor,
  ) {
    final center = viewport.worldToScreen(plume.center);
    final areaColor = colors.areaColor(plume.primaryColorIndex);

    canvas.drawCircle(
      center,
      math.max(9.0, 11.0 * factor),
      Paint()
        ..color = colors.accent.withValues(alpha: 0.22)
        ..style = PaintingStyle.fill,
    );
    final coreRadius = math.max(5.0, 6.0 * factor);
    canvas.drawCircle(
      center,
      coreRadius,
      Paint()
        ..color = areaColor
        ..style = PaintingStyle.fill,
    );
    canvas.drawCircle(
      center,
      coreRadius,
      Paint()
        ..color = colors.text
        ..style = PaintingStyle.stroke
        ..strokeWidth = math.max(2.0, 2.5 * factor),
    );

    final painter = TextPainter(
      text: TextSpan(
        text: plume.name,
        style: family.merge(
          TextStyle(
            color: colors.bg,
            fontSize: 12.5,
            fontWeight: FontWeight.w600,
          ),
        ),
      ),
      textDirection: TextDirection.ltr,
      maxLines: 1,
    )..layout();

    final pillWidth = painter.width + 22.0;
    const pillHeight = 26.0;
    var left = center.dx + 14.0;
    if (left + pillWidth > size.width - 8.0) {
      left = center.dx - 14.0 - pillWidth;
    }
    left = left
        .clamp(8.0, math.max(8.0, size.width - pillWidth - 8.0))
        .toDouble();
    final top = (center.dy - 34.0)
        .clamp(8.0, math.max(8.0, size.height - pillHeight - 8.0))
        .toDouble();

    final pillRect = RRect.fromRectAndRadius(
      Rect.fromLTWH(left, top, pillWidth, pillHeight),
      const Radius.circular(13.0),
    );
    canvas.drawRRect(
      pillRect,
      Paint()
        ..color = colors.text
        ..style = PaintingStyle.fill,
    );
    painter.paint(
      canvas,
      Offset(left + 11.0, top + (pillHeight - painter.height) / 2.0),
    );
  }

  void _drawCenteredText(
    Canvas canvas,
    String text,
    Offset center,
    TextStyle style, {
    double? maxWidth,
  }) {
    final painter = TextPainter(
      text: TextSpan(text: text, style: family.merge(style)),
      textDirection: TextDirection.ltr,
      maxLines: 1,
      ellipsis: '…',
    )..layout(maxWidth: maxWidth ?? double.infinity);
    painter.paint(
      canvas,
      Offset(center.dx - painter.width / 2.0, center.dy - painter.height / 2.0),
    );
  }

  void _drawDashedCircle(
    Canvas canvas,
    Offset center,
    double radius,
    Paint paint, {
    required double dashLength,
    required double gapLength,
  }) {
    final circumference = 2.0 * math.pi * radius;
    if (circumference <= 0) {
      return;
    }
    final step = dashLength + gapLength;
    final segments = math.max(6, (circumference / step).floor());
    final sweepPerSegment = (2.0 * math.pi) / segments;
    final dashSweep = sweepPerSegment * (dashLength / step);
    final rect = Rect.fromCircle(center: center, radius: radius);
    for (var i = 0; i < segments; i++) {
      canvas.drawArc(rect, i * sweepPerSegment, dashSweep, false, paint);
    }
  }

  @override
  bool shouldRepaint(_ClustersPainter oldDelegate) =>
      oldDelegate.layout != layout ||
      oldDelegate.viewport.size != viewport.size ||
      oldDelegate.viewport.zoom != viewport.zoom ||
      oldDelegate.viewport.pan != viewport.pan ||
      oldDelegate.colors != colors ||
      oldDelegate.selection != selection ||
      oldDelegate.family != family;
}

class AtlasZoomControls extends StatelessWidget {
  const AtlasZoomControls({
    super.key,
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
        key: const Key('atlas-zoom-controls'),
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
              buttonKey: const Key('atlas-zoom-in'),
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
            Container(width: 38, height: 1, color: colors.line),
            _ZoomButton(
              buttonKey: const Key('atlas-zoom-out'),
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
            Container(width: 38, height: 1, color: colors.line),
            _ZoomButton(
              buttonKey: const Key('atlas-zoom-fit'),
              label: 'Fit graph',
              onTap: onFit,
              child: CustomPaint(
                size: const Size(16, 16),
                painter: _FitIconPainter(color: colors.text),
              ),
            ),
          ],
        ),
      ),
    );
  }
}

class _ZoomButton extends StatelessWidget {
  const _ZoomButton({
    required this.buttonKey,
    required this.label,
    required this.onTap,
    required this.child,
  });

  final Key buttonKey;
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
          key: buttonKey,
          focusColor: colors.focus.withValues(alpha: 0.3),
          hoverColor: colors.raised,
          onTap: onTap,
          child: SizedBox(width: 38, height: 38, child: Center(child: child)),
        ),
      ),
    );
  }
}

class _FitIconPainter extends CustomPainter {
  const _FitIconPainter({required this.color});

  final Color color;

  @override
  void paint(Canvas canvas, Size size) {
    final scale = size.width / 24.0;
    final paint = Paint()
      ..color = color
      ..style = PaintingStyle.stroke
      ..strokeWidth = 1.8 * scale
      ..strokeCap = StrokeCap.round
      ..strokeJoin = StrokeJoin.round;

    final path = Path()
      ..moveTo(4 * scale, 9 * scale)
      ..lineTo(4 * scale, 4 * scale)
      ..lineTo(9 * scale, 4 * scale)
      ..moveTo(20 * scale, 9 * scale)
      ..lineTo(20 * scale, 4 * scale)
      ..lineTo(15 * scale, 4 * scale)
      ..moveTo(4 * scale, 15 * scale)
      ..lineTo(4 * scale, 20 * scale)
      ..lineTo(9 * scale, 20 * scale)
      ..moveTo(20 * scale, 15 * scale)
      ..lineTo(20 * scale, 20 * scale)
      ..lineTo(15 * scale, 20 * scale);
    canvas.drawPath(path, paint);
  }

  @override
  bool shouldRepaint(_FitIconPainter oldDelegate) => oldDelegate.color != color;
}

class _ClustersLegend extends StatelessWidget {
  const _ClustersLegend({required this.colors});

  final PlumageColors colors;

  @override
  Widget build(BuildContext context) {
    final style = TextStyle(color: colors.textMuted, fontSize: 12);
    return Wrap(
      key: const Key('atlas-clusters-legend'),
      spacing: 18,
      runSpacing: 6,
      crossAxisAlignment: WrapCrossAlignment.center,
      children: [
        _LegendSwatch(
          label: PausedRoost.of(context) ? 'plume paused' : 'plume present',
          style: style,
          mark: Container(
            width: 8,
            height: 8,
            decoration: BoxDecoration(
              color: colors.areaColor(0),
              shape: BoxShape.circle,
            ),
          ),
        ),
        _LegendSwatch(
          label: 'waiting on design',
          style: style,
          mark: Container(
            width: 9,
            height: 9,
            decoration: BoxDecoration(
              color: colors.attention,
              shape: BoxShape.circle,
            ),
          ),
        ),
        _LegendSwatch(
          label: 'no plumes',
          style: style,
          mark: CustomPaint(
            size: const Size(10, 10),
            painter: _DashedSwatchPainter(color: colors.textMuted),
          ),
        ),
        Text(
          'Hub size is plumes in the area. Thick links are items two areas share.',
          style: style,
        ),
      ],
    );
  }
}

class _LegendSwatch extends StatelessWidget {
  const _LegendSwatch({
    required this.mark,
    required this.label,
    required this.style,
  });

  final Widget mark;
  final String label;
  final TextStyle style;

  @override
  Widget build(BuildContext context) {
    return Row(
      mainAxisSize: MainAxisSize.min,
      children: [
        mark,
        const SizedBox(width: 7),
        Text(label, style: style),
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
      ..style = PaintingStyle.stroke
      ..strokeWidth = 1.2;
    final rect = Rect.fromCircle(
      center: Offset(size.width / 2, size.height / 2),
      radius: size.width / 2 - 1,
    );
    const segments = 6;
    const sweep = (2.0 * math.pi) / segments;
    for (var i = 0; i < segments; i++) {
      canvas.drawArc(rect, i * sweep, sweep * 0.5, false, paint);
    }
  }

  @override
  bool shouldRepaint(_DashedSwatchPainter oldDelegate) =>
      oldDelegate.color != color;
}

class ClustersInspector extends StatelessWidget {
  const ClustersInspector({
    super.key,
    required this.clusters,
    required this.layout,
    required this.plumesCount,
    required this.selection,
    required this.onSelect,
    required this.onFocusArea,
    this.building = const {},
    this.isPaused = false,
    this.checks = const {},
    this.recent = const {},
    this.onOpenItem,
  });

  final bool isPaused;
  final Map<String, CardDto> building;
  final Map<String, ({int done, int total})> checks;
  final Map<String, List<CardDto>> recent;
  final VoidCallback? onOpenItem;
  final ClustersDto clusters;
  final ClustersLayout layout;
  final int? plumesCount;
  final ClustersSelection? selection;
  final ValueChanged<ClustersSelection?> onSelect;
  final ValueChanged<String> onFocusArea;

  @override
  Widget build(BuildContext context) {
    return switch (selection) {
      SelectedArea(:final tag) => _buildAreaInspector(context, tag),
      SelectedPlume(:final name) => _buildPlumeInspector(context, name),
      null => _buildOverview(context),
    };
  }

  Widget _buildOverview(BuildContext context) {
    final colors = PlumageTheme.of(context);
    final plumeValue = plumesCount == null ? 'Not available' : '$plumesCount';
    final sortedLinks = List<AreaLinkDto>.of(clusters.links)
      ..sort((first, second) {
        final byShared = second.shared.compareTo(first.shared);
        if (byShared != 0) {
          return byShared;
        }
        return first.first.compareTo(second.first);
      });

    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        Text(
          'Areas',
          style: TextStyle(
            color: colors.text,
            fontSize: 22,
            fontWeight: FontWeight.w600,
          ),
        ),
        const SizedBox(height: 4),
        Text(
          'Board work grouped by tag',
          style: TextStyle(color: colors.textMuted, fontSize: 13),
        ),
        const SizedBox(height: AtlasSpacing.inspectorGap),
        Row(
          children: [
            Expanded(
              child: _InspectorMetric(
                value: '${clusters.areas.length}',
                label: 'areas',
              ),
            ),
            const SizedBox(width: 10),
            Expanded(
              child: _InspectorMetric(
                value: '${clusters.links.length}',
                label: 'links',
              ),
            ),
          ],
        ),
        const SizedBox(height: 10),
        _InspectorMetric(
          value: plumeValue,
          label: isPaused ? 'plumes paused' : 'plumes present',
        ),
        const SizedBox(height: AtlasSpacing.inspectorGap),
        _SectionHeading('Areas by size'),
        const SizedBox(height: AtlasSpacing.sectionGap),
        for (final hub in layout.hubs) ...[
          _AreaListRow(
            hub: hub,
            color: colors.areaColor(hub.colorIndex),
            onTap: () => onSelect(SelectedArea(hub.area.tag)),
          ),
          const SizedBox(height: 8),
        ],
        if (sortedLinks.isNotEmpty) ...[
          const SizedBox(height: AtlasSpacing.sectionGap),
          _SectionHeading('Shared items'),
          const SizedBox(height: AtlasSpacing.sectionGap),
          for (final link in sortedLinks.take(6)) ...[
            _LinkRow(link: link, layout: layout),
            const SizedBox(height: 10),
          ],
        ],
      ],
    );
  }

  Widget _buildAreaInspector(BuildContext context, String tag) {
    final hub = layout.hubForTag(tag);
    if (hub == null) {
      return _buildOverview(context);
    }
    final colors = PlumageTheme.of(context);
    final area = hub.area;
    final areaColor = colors.areaColor(hub.colorIndex);
    final ringColor = hub.isWaiting ? colors.attention : areaColor;
    final plumes = area.plumes;

    final neighbours = <(ClusterHub, int)>[];
    for (final link in clusters.links) {
      final otherTag = link.first == tag
          ? link.second
          : link.second == tag
          ? link.first
          : null;
      if (otherTag == null) {
        continue;
      }
      final other = layout.hubForTag(otherTag);
      if (other != null) {
        neighbours.add((other, link.shared));
      }
    }
    neighbours.sort((first, second) {
      final byShared = second.$2.compareTo(first.$2);
      if (byShared != 0) {
        return byShared;
      }
      return first.$1.area.tag.compareTo(second.$1.area.tag);
    });

    final subtitle = area.waiting > 0
        ? '${_counted(area.items, 'item', 'items')} · ${area.waiting} waiting'
        : _counted(area.items, 'item', 'items');

    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        _InspectorHeader(
          badgeColor: ringColor,
          dotColor: areaColor,
          title: area.tag,
          subtitle: subtitle,
        ),
        const SizedBox(height: AtlasSpacing.inspectorGap),
        Row(
          children: [
            Expanded(
              child: _InspectorMetric(value: '${area.items}', label: 'items'),
            ),
            const SizedBox(width: 10),
            Expanded(
              child: _InspectorMetric(value: '${area.open}', label: 'open'),
            ),
            const SizedBox(width: 10),
            Expanded(
              child: _InspectorMetric(
                value: '${area.waiting}',
                label: 'waiting',
              ),
            ),
          ],
        ),
        const SizedBox(height: 10),
        _InspectorMetric(
          value: plumes == null ? 'Not available' : '${plumes.length}',
          label: isPaused ? 'plumes paused' : 'plumes present',
        ),
        const SizedBox(height: AtlasSpacing.inspectorGap),
        _SectionHeading(isPaused ? 'Plumes paused' : 'Plumes present'),
        const SizedBox(height: AtlasSpacing.sectionGap),
        if (plumes == null)
          Text(
            'Plume presence is not available.',
            style: TextStyle(color: colors.textMuted, fontSize: 13),
          )
        else if (plumes.isEmpty)
          Text(
            isPaused
                ? 'No plumes paused in this area.'
                : 'No plumes present in this area.',
            style: TextStyle(color: colors.textMuted, fontSize: 13),
          )
        else
          Wrap(
            spacing: 8,
            runSpacing: 8,
            children: [
              for (final name in plumes)
                _DotPill(
                  label: name,
                  dotColor: areaColor,
                  onTap: () => onSelect(SelectedPlume(name)),
                ),
            ],
          ),
        const SizedBox(height: AtlasSpacing.inspectorGap),
        _SectionHeading('Shares most with'),
        const SizedBox(height: AtlasSpacing.sectionGap),
        if (neighbours.isEmpty)
          Text(
            'No shared items with other areas.',
            style: TextStyle(color: colors.textMuted, fontSize: 13),
          )
        else
          for (final (other, shared) in neighbours) ...[
            _NeighbourRow(
              tag: other.area.tag,
              dotColor: colors.areaColor(other.colorIndex),
              shared: shared,
              onTap: () => onSelect(SelectedArea(other.area.tag)),
            ),
            const SizedBox(height: 10),
          ],
        const SizedBox(height: AtlasSpacing.inspectorGap),
        Wrap(
          spacing: 10,
          runSpacing: 10,
          children: [
            _InspectorAction(
              label: 'Focus on ${area.tag}',
              primary: true,
              onTap: () => onFocusArea(area.tag),
            ),
            _InspectorAction(
              label: 'All areas',
              primary: false,
              onTap: () => onSelect(null),
            ),
          ],
        ),
      ],
    );
  }

  Widget _buildPlumeInspector(BuildContext context, String name) {
    final plume = layout.plumeForName(name);
    if (plume == null) {
      return _buildOverview(context);
    }
    final colors = PlumageTheme.of(context);
    final primaryColor = colors.areaColor(plume.primaryColorIndex);
    final hubs = [
      for (final tag in plume.areaTags)
        if (layout.hubForTag(tag) != null) layout.hubForTag(tag)!,
    ];

    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        _InspectorHeader(
          badgeColor: primaryColor,
          dotColor: primaryColor,
          title: plume.name,
          subtitle:
              '${isPaused ? 'Paused in' : 'Present in'} ${_counted(hubs.length, 'area', 'areas')}',
        ),
        const SizedBox(height: AtlasSpacing.inspectorGap),
        if (building[name] case final card?) ...[
          Container(
            key: Key('plume-building-${card.name}'),
            width: double.infinity,
            padding: const EdgeInsets.all(16),
            decoration: BoxDecoration(
              color: colors.raised,
              borderRadius: BorderRadius.circular(AtlasSpacing.cardRadius),
            ),
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Text(
                  isPaused
                      ? 'Paused, keeping ${card.name}: ${card.subtitle}'
                      : 'Building ${card.name}: ${card.subtitle}',
                  style: TextStyle(
                    color: colors.text,
                    fontSize: 15,
                    fontWeight: FontWeight.w500,
                  ),
                ),
                if (checks[card.name] case final progress?) ...[
                  const SizedBox(height: 12),
                  ClipRRect(
                    borderRadius: BorderRadius.circular(3),
                    child: LinearProgressIndicator(
                      value: progress.total == 0
                          ? 0
                          : progress.done / progress.total,
                      minHeight: 6,
                      color: isPaused ? colors.textMuted : colors.working,
                      backgroundColor: colors.line,
                    ),
                  ),
                  const SizedBox(height: 8),
                  Text(
                    '${progress.done} of ${progress.total} checks done. ${_sentence(card.when)}',
                    style: TextStyle(color: colors.textMuted, fontSize: 12),
                  ),
                ] else ...[
                  const SizedBox(height: 6),
                  Text(
                    _sentence(card.when),
                    style: TextStyle(color: colors.textMuted, fontSize: 12),
                  ),
                ],
              ],
            ),
          ),
          const SizedBox(height: AtlasSpacing.inspectorGap),
        ],
        _SectionHeading('Areas'),
        const SizedBox(height: AtlasSpacing.sectionGap),
        Wrap(
          spacing: 8,
          runSpacing: 8,
          children: [
            for (final hub in hubs)
              _DotPill(
                label: hub.area.tag,
                dotColor: colors.areaColor(hub.colorIndex),
                onTap: () => onSelect(SelectedArea(hub.area.tag)),
              ),
          ],
        ),
        if (recent[name] case final cards? when cards.isNotEmpty) ...[
          const SizedBox(height: AtlasSpacing.inspectorGap),
          _SectionHeading('Recent'),
          const SizedBox(height: AtlasSpacing.sectionGap),
          for (final card in cards)
            Padding(
              padding: const EdgeInsets.only(bottom: 10),
              child: Row(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  Expanded(
                    child: Text(
                      card.name,
                      style: TextStyle(color: colors.text2, fontSize: 14),
                    ),
                  ),
                  const SizedBox(width: 12),
                  Text(
                    card.when,
                    style: TextStyle(color: colors.textMuted, fontSize: 12),
                  ),
                ],
              ),
            ),
        ],
        const Spacer(),
        const SizedBox(height: AtlasSpacing.inspectorGap),
        Wrap(
          spacing: 10,
          runSpacing: 10,
          children: [
            if (hubs.isNotEmpty)
              _InspectorAction(
                label: 'Focus on ${hubs.first.area.tag}',
                primary: true,
                onTap: () => onFocusArea(hubs.first.area.tag),
              ),
            if (building[name] != null && onOpenItem != null)
              _InspectorAction(
                label: 'Open item',
                primary: false,
                onTap: onOpenItem!,
              )
            else
              _InspectorAction(
                label: 'All areas',
                primary: false,
                onTap: () => onSelect(null),
              ),
          ],
        ),
      ],
    );
  }
}

String _sentence(String when) =>
    when.isEmpty ? '' : '${when[0].toUpperCase()}${when.substring(1)}.';

class _InspectorHeader extends StatelessWidget {
  const _InspectorHeader({
    required this.badgeColor,
    required this.dotColor,
    required this.title,
    required this.subtitle,
  });

  final Color badgeColor;
  final Color dotColor;
  final String title;
  final String subtitle;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    return Row(
      children: [
        Container(
          width: 44,
          height: 44,
          decoration: BoxDecoration(
            color: Color.lerp(colors.panel, badgeColor, 0.22),
            shape: BoxShape.circle,
            border: Border.all(color: badgeColor, width: 2),
          ),
          child: Center(
            child: Container(
              width: 12,
              height: 12,
              decoration: BoxDecoration(
                color: dotColor,
                shape: BoxShape.circle,
              ),
            ),
          ),
        ),
        const SizedBox(width: 14),
        Expanded(
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              Text(
                title,
                overflow: TextOverflow.ellipsis,
                style: TextStyle(
                  color: colors.text,
                  fontSize: 22,
                  fontWeight: FontWeight.w600,
                ),
              ),
              const SizedBox(height: 3),
              Text(
                subtitle,
                style: TextStyle(color: colors.textMuted, fontSize: 13),
              ),
            ],
          ),
        ),
      ],
    );
  }
}

class _InspectorMetric extends StatelessWidget {
  const _InspectorMetric({required this.value, required this.label});

  final String value;
  final String label;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    return Container(
      width: double.infinity,
      padding: const EdgeInsets.all(14),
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
          const SizedBox(height: 2),
          Text(label, style: TextStyle(color: colors.textMuted, fontSize: 12)),
        ],
      ),
    );
  }
}

class _SectionHeading extends StatelessWidget {
  const _SectionHeading(this.text);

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

class _DotPill extends StatelessWidget {
  const _DotPill({
    required this.label,
    required this.dotColor,
    required this.onTap,
  });

  final String label;
  final Color dotColor;
  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    return Material(
      color: colors.raised,
      borderRadius: BorderRadius.circular(999),
      clipBehavior: Clip.antiAlias,
      child: InkWell(
        focusColor: colors.focus.withValues(alpha: 0.3),
        onTap: onTap,
        child: Padding(
          padding: const EdgeInsets.symmetric(horizontal: 10, vertical: 4),
          child: Row(
            mainAxisSize: MainAxisSize.min,
            children: [
              Container(
                width: 8,
                height: 8,
                decoration: BoxDecoration(
                  color: dotColor,
                  shape: BoxShape.circle,
                ),
              ),
              const SizedBox(width: 6),
              Text(label, style: TextStyle(color: colors.text2, fontSize: 12)),
            ],
          ),
        ),
      ),
    );
  }
}

class _AreaListRow extends StatelessWidget {
  const _AreaListRow({
    required this.hub,
    required this.color,
    required this.onTap,
  });

  final ClusterHub hub;
  final Color color;
  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    final plumes = hub.area.plumes;
    final plumeSubtitle = plumes == null
        ? null
        : plumes.isEmpty
        ? 'no plumes'
        : _counted(plumes.length, 'plume', 'plumes');
    return Material(
      color: Colors.transparent,
      borderRadius: BorderRadius.circular(10),
      clipBehavior: Clip.antiAlias,
      child: InkWell(
        focusColor: colors.focus.withValues(alpha: 0.3),
        hoverColor: colors.raised,
        onTap: onTap,
        child: Padding(
          padding: const EdgeInsets.symmetric(horizontal: 6, vertical: 6),
          child: Row(
            children: [
              Container(
                width: 8,
                height: 8,
                decoration: BoxDecoration(
                  color: hub.isWaiting ? colors.attention : color,
                  shape: BoxShape.circle,
                ),
              ),
              const SizedBox(width: 8),
              Expanded(
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    Text(
                      hub.area.tag,
                      overflow: TextOverflow.ellipsis,
                      style: TextStyle(color: colors.text2, fontSize: 14),
                    ),
                    if (plumeSubtitle != null)
                      Text(
                        plumeSubtitle,
                        overflow: TextOverflow.ellipsis,
                        style: TextStyle(color: colors.textMuted, fontSize: 11),
                      ),
                  ],
                ),
              ),
              const SizedBox(width: 12),
              Text(
                _counted(hub.area.items, 'item', 'items'),
                style: TextStyle(color: colors.textMuted, fontSize: 12),
              ),
            ],
          ),
        ),
      ),
    );
  }
}

class _LinkRow extends StatelessWidget {
  const _LinkRow({required this.link, required this.layout});

  final AreaLinkDto link;
  final ClustersLayout layout;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    final firstHub = layout.hubForTag(link.first);
    final secondHub = layout.hubForTag(link.second);
    return Row(
      children: [
        if (firstHub != null)
          Container(
            width: 7,
            height: 7,
            margin: const EdgeInsets.only(right: 6),
            decoration: BoxDecoration(
              color: colors.areaColor(firstHub.colorIndex),
              shape: BoxShape.circle,
            ),
          ),
        Expanded(
          child: Text(
            '${link.first} · ${link.second}',
            overflow: TextOverflow.ellipsis,
            style: TextStyle(color: colors.text2, fontSize: 13),
          ),
        ),
        if (secondHub != null)
          Container(
            width: 7,
            height: 7,
            margin: const EdgeInsets.only(right: 8),
            decoration: BoxDecoration(
              color: colors.areaColor(secondHub.colorIndex),
              shape: BoxShape.circle,
            ),
          ),
        Text(
          _counted(link.shared, 'item', 'items'),
          style: TextStyle(color: colors.textMuted, fontSize: 12),
        ),
      ],
    );
  }
}

class _NeighbourRow extends StatelessWidget {
  const _NeighbourRow({
    required this.tag,
    required this.dotColor,
    required this.shared,
    required this.onTap,
  });

  final String tag;
  final Color dotColor;
  final int shared;
  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    return Material(
      color: Colors.transparent,
      borderRadius: BorderRadius.circular(10),
      clipBehavior: Clip.antiAlias,
      child: InkWell(
        focusColor: colors.focus.withValues(alpha: 0.3),
        hoverColor: colors.raised,
        onTap: onTap,
        child: Padding(
          padding: const EdgeInsets.symmetric(horizontal: 6, vertical: 4),
          child: Row(
            children: [
              Container(
                width: 8,
                height: 8,
                decoration: BoxDecoration(
                  color: dotColor,
                  shape: BoxShape.circle,
                ),
              ),
              const SizedBox(width: 8),
              Expanded(
                child: Text(
                  tag,
                  overflow: TextOverflow.ellipsis,
                  style: TextStyle(color: colors.text2, fontSize: 14),
                ),
              ),
              const SizedBox(width: 12),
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

class _InspectorAction extends StatelessWidget {
  const _InspectorAction({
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
        side: BorderSide(color: primary ? colors.accent : colors.line),
      ),
      clipBehavior: Clip.antiAlias,
      child: InkWell(
        focusColor: colors.focus.withValues(alpha: 0.3),
        onTap: onTap,
        child: Padding(
          padding: const EdgeInsets.symmetric(horizontal: 14, vertical: 8),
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

String _counted(int count, String singular, String plural) =>
    count == 1 ? '1 $singular' : '$count $plural';
