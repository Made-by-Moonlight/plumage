import 'dart:math' as math;

import 'package:core_bridge/core_bridge.dart';
import 'package:design_system/design_system.dart';
import 'package:material_ui/material_ui.dart';

enum FocusPieceKind { decision, work, verification, plume }

class FocusPiece {
  const FocusPiece({
    required this.kind,
    required this.name,
    required this.status,
    required this.offset,
  });

  final FocusPieceKind kind;
  final String name;
  final CardStatus? status;
  final Offset offset;
}

class FocusPieceLink {
  const FocusPieceLink({required this.from, required this.to});

  final Offset from;
  final Offset to;
}

class FocusGraphLayout {
  const FocusGraphLayout({
    required this.pieces,
    required this.decisionLinks,
    required this.workLinks,
    required this.verificationLinks,
    required this.plumeLinks,
    required this.reachLinks,
  });

  final List<FocusPiece> pieces;
  final List<FocusPieceLink> decisionLinks;
  final List<FocusPieceLink> workLinks;
  final List<FocusPieceLink> verificationLinks;
  final List<FocusPieceLink> plumeLinks;
  final List<FocusPieceLink> reachLinks;

  bool get isEmpty => pieces.isEmpty;

  static const empty = FocusGraphLayout(
    pieces: [],
    decisionLinks: [],
    workLinks: [],
    verificationLinks: [],
    plumeLinks: [],
    reachLinks: [],
  );

  static const double _labelHeight = 40.0;
  static const double _labelRise = 11.0;

  static double labelWidth(String name, {required bool bold}) {
    final painter = TextPainter(
      text: TextSpan(
        text: name,
        style: TextStyle(
          fontSize: bold ? 12 : 11,
          fontWeight: bold ? FontWeight.w500 : FontWeight.w400,
        ),
      ),
      textDirection: TextDirection.ltr,
      maxLines: 1,
    )..layout();
    return math.max(painter.width + 8, 24);
  }

  static void _spread(List<_Draft> drafts, List<Rect> obstacles, Size size) {
    Rect boxOf(_Draft draft) => Rect.fromLTWH(
      draft.offset.dx - draft.width / 2,
      draft.offset.dy - _labelRise,
      draft.width,
      _labelHeight,
    );
    for (var round = 0; round < 200; round++) {
      var moved = false;
      for (var first = 0; first < drafts.length; first++) {
        for (var second = first + 1; second < drafts.length; second++) {
          final one = boxOf(drafts[first]).inflate(2);
          final other = boxOf(drafts[second]).inflate(2);
          final across = one.intersect(other);
          if (across.width <= 0 || across.height <= 0) {
            continue;
          }
          moved = true;
          final sign = drafts[first].offset.dx <= drafts[second].offset.dx
              ? 1.0
              : -1.0;
          final lift = drafts[first].offset.dy <= drafts[second].offset.dy
              ? 1.0
              : -1.0;
          if (across.width < across.height) {
            final shift = Offset(sign * (across.width / 2 + 0.5), 0);
            drafts[first].offset -= shift;
            drafts[second].offset += shift;
          } else {
            final shift = Offset(0, lift * (across.height / 2 + 0.5));
            drafts[first].offset -= shift;
            drafts[second].offset += shift;
          }
        }
        for (final obstacle in obstacles) {
          final across = boxOf(drafts[first]).inflate(2).intersect(obstacle);
          if (across.width <= 0 || across.height <= 0) {
            continue;
          }
          moved = true;
          final from = boxOf(drafts[first]).center - obstacle.center;
          if (across.width < across.height) {
            drafts[first].offset += Offset(
              (from.dx >= 0 ? 1 : -1) * (across.width + 0.5),
              0,
            );
          } else {
            drafts[first].offset += Offset(
              0,
              (from.dy >= 0 ? 1 : -1) * (across.height + 0.5),
            );
          }
        }
      }
      for (final draft in drafts) {
        draft.offset = Offset(
          draft.offset.dx.clamp(
            draft.width / 2 + 6,
            size.width - draft.width / 2 - 6,
          ),
          draft.offset.dy.clamp(
            _labelRise + 6,
            size.height - _labelHeight + _labelRise - 6,
          ),
        );
      }
      if (!moved) {
        break;
      }
    }
  }

  static FocusGraphLayout compute({
    required FocusDto focus,
    required BoardDto? board,
    required LineageDto? lineage,
    required Size size,
    required Map<String, Offset> neighbourOffsets,
    List<Rect> obstacles = const [],
  }) {
    if (board == null || lineage == null) {
      return empty;
    }
    final tag = focus.area.tag;
    final cards = <String, CardDto>{
      for (final column in [board.waiting, ...board.columns])
        for (final card in column.cards) card.name: card,
    };
    final inArea = lineage.work
        .where((item) => cards[item.name]?.tags.contains(tag) ?? false)
        .toList();
    final middle = Offset(size.width / 2, size.height / 2);
    final halfWidth = math.max(size.width / 2 - 70, 40.0);
    final halfHeight = math.max(size.height / 2 - 50, 40.0);
    Offset at(double angle, double share) =>
        middle +
        Offset(
          math.cos(angle) * halfWidth * share,
          math.sin(angle) * halfHeight * share,
        );
    final groups = <String?, List<LineageItemDto>>{};
    for (final item in inArea) {
      groups.putIfAbsent(item.decision, () => []).add(item);
    }
    final keys = groups.keys.toList()
      ..sort((a, b) => (a ?? '~').compareTo(b ?? '~'));
    double weight(String? key) => [
      for (final item in groups[key]!)
        1.0 +
            item.verifications.length * 0.6 +
            (cards[item.name]?.holder == null ? 0.0 : 0.4),
    ].fold(0.0, (sum, one) => sum + one);
    final total = keys.fold(0.0, (sum, key) => sum + weight(key));
    final drafts = <_Draft>[];
    var cursor = -math.pi / 2;
    for (final key in keys) {
      final sector = 2 * math.pi * weight(key) / total;
      final start = cursor;
      cursor += sector;
      final members = groups[key]!;
      int? anchor;
      if (key != null) {
        anchor = drafts.length;
        drafts.add(
          _Draft(
            FocusPieceKind.decision,
            key,
            null,
            at(start + sector / 2, 0.36),
            null,
          ),
        );
      }
      var used = start;
      for (var index = 0; index < members.length; index++) {
        final item = members[index];
        final share =
            1.0 +
            item.verifications.length * 0.6 +
            (cards[item.name]?.holder == null ? 0.0 : 0.4);
        final span = sector * share / weight(key);
        final angle = used + span / 2;
        used += span;
        final ring = index.isEven ? 0.62 : 0.74;
        final workAt = drafts.length;
        drafts.add(
          _Draft(
            FocusPieceKind.work,
            item.name,
            item.status,
            at(angle, ring),
            anchor,
          ),
        );
        final checks = [
          for (final name in item.verifications)
            lineage.verifications.where((one) => one.name == name).firstOrNull,
        ].whereType<LineageItemDto>().toList();
        for (var check = 0; check < checks.length; check++) {
          final fan = span * 0.3 * (check - (checks.length - 1) / 2);
          drafts.add(
            _Draft(
              FocusPieceKind.verification,
              checks[check].name,
              checks[check].status,
              at(angle + fan + span * 0.12, 0.92),
              workAt,
            ),
          );
        }
        final holder = cards[item.name]?.holder;
        if (holder != null) {
          drafts.add(
            _Draft(
              FocusPieceKind.plume,
              holder,
              null,
              at(angle - span * 0.3, 0.98),
              workAt,
            ),
          );
        }
      }
    }
    _spread(drafts, obstacles, size);
    final pieces = <FocusPiece>[];
    final decisionLinks = <FocusPieceLink>[];
    final workLinks = <FocusPieceLink>[];
    final verificationLinks = <FocusPieceLink>[];
    final plumeLinks = <FocusPieceLink>[];
    final reachLinks = <FocusPieceLink>[];
    for (final draft in drafts) {
      pieces.add(
        FocusPiece(
          kind: draft.kind,
          name: draft.name,
          status: draft.status,
          offset: draft.offset,
        ),
      );
      final from = draft.parent == null ? middle : drafts[draft.parent!].offset;
      final link = FocusPieceLink(from: from, to: draft.offset);
      switch (draft.kind) {
        case FocusPieceKind.decision:
          decisionLinks.add(link);
        case FocusPieceKind.work:
          workLinks.add(link);
          for (final other in cards[draft.name]?.tags ?? const <String>[]) {
            final far = neighbourOffsets[other];
            if (far != null) {
              reachLinks.add(FocusPieceLink(from: draft.offset, to: far));
            }
          }
        case FocusPieceKind.verification:
          verificationLinks.add(link);
        case FocusPieceKind.plume:
          plumeLinks.add(link);
      }
    }
    return FocusGraphLayout(
      pieces: pieces,
      decisionLinks: decisionLinks,
      workLinks: workLinks,
      verificationLinks: verificationLinks,
      plumeLinks: plumeLinks,
      reachLinks: reachLinks,
    );
  }
}

class _Draft {
  _Draft(this.kind, this.name, this.status, this.offset, this.parent)
    : width = FocusGraphLayout.labelWidth(
        name,
        bold: kind != FocusPieceKind.plume,
      );

  final FocusPieceKind kind;
  final String name;
  final CardStatus? status;
  Offset offset;
  final int? parent;
  final double width;
}

class FocusGraphEdges extends CustomPainter {
  const FocusGraphEdges(this.layout, this.colors);

  final FocusGraphLayout layout;
  final PlumageColors colors;

  Path _curve(FocusPieceLink link) {
    final mid = (link.from + link.to) / 2;
    final bend = Offset(link.to.dy - link.from.dy, link.from.dx - link.to.dx);
    return Path()
      ..moveTo(link.from.dx, link.from.dy)
      ..quadraticBezierTo(
        mid.dx + bend.dx * 0.12,
        mid.dy + bend.dy * 0.12,
        link.to.dx,
        link.to.dy,
      );
  }

  void _stroke(Canvas canvas, List<FocusPieceLink> links, Color color) {
    final paint = Paint()
      ..style = PaintingStyle.stroke
      ..strokeWidth = 1.4
      ..color = color;
    for (final link in links) {
      canvas.drawPath(_curve(link), paint);
    }
  }

  @override
  void paint(Canvas canvas, Size size) {
    final dashed = Paint()
      ..style = PaintingStyle.stroke
      ..strokeWidth = 1
      ..color = colors.edge;
    for (final link in layout.reachLinks) {
      for (final metric in _curve(link).computeMetrics()) {
        var at = 0.0;
        while (at < metric.length) {
          canvas.drawPath(metric.extractPath(at, at + 4), dashed);
          at += 8;
        }
      }
    }
    _stroke(canvas, layout.plumeLinks, colors.edge);
    _stroke(canvas, layout.decisionLinks, colors.work);
    _stroke(canvas, layout.workLinks, colors.decision);
    _stroke(canvas, layout.verificationLinks, colors.verification);
  }

  @override
  bool shouldRepaint(FocusGraphEdges old) =>
      old.layout != layout || old.colors != colors;
}

class FocusPieceView extends StatelessWidget {
  const FocusPieceView({super.key, required this.piece, required this.colors});

  final FocusPiece piece;
  final PlumageColors colors;

  Color get _fill => switch (piece.status) {
    CardStatus.done => colors.work,
    CardStatus.inProgress => Color.lerp(colors.canvas, colors.work, 0.45)!,
    CardStatus.waiting => colors.attention,
    CardStatus.open || null => Colors.transparent,
  };

  Widget _shape() {
    switch (piece.kind) {
      case FocusPieceKind.decision:
        return Transform.rotate(
          angle: math.pi / 4,
          child: Container(
            width: 16,
            height: 16,
            decoration: BoxDecoration(
              color: colors.decision,
              border: Border.all(color: colors.decision, width: 2),
            ),
          ),
        );
      case FocusPieceKind.work:
        return Container(
          width: 18,
          height: 18,
          decoration: BoxDecoration(
            color: piece.status == CardStatus.open ? colors.work : _fill,
            borderRadius: BorderRadius.circular(4),
            border: Border.all(
              color: piece.status == CardStatus.waiting
                  ? colors.attention
                  : colors.work,
              width: 2,
            ),
          ),
        );
      case FocusPieceKind.verification:
        return Container(
          width: 18,
          height: 18,
          decoration: BoxDecoration(
            color: piece.status == CardStatus.done
                ? colors.verification
                : Colors.transparent,
            borderRadius: BorderRadius.circular(4),
            border: Border.all(color: colors.verification, width: 2),
          ),
        );
      case FocusPieceKind.plume:
        return Container(
          width: 10,
          height: 10,
          decoration: BoxDecoration(
            color: colors.areaColor(
              piece.name.codeUnits.fold(0, (sum, unit) => sum + unit),
            ),
            shape: BoxShape.circle,
          ),
        );
    }
  }

  @override
  Widget build(BuildContext context) {
    final bold =
        piece.kind == FocusPieceKind.decision ||
        piece.kind == FocusPieceKind.work ||
        piece.kind == FocusPieceKind.verification;
    final width = FocusGraphLayout.labelWidth(piece.name, bold: bold);
    return Positioned(
      left: piece.offset.dx - width / 2,
      top: piece.offset.dy - 9,
      width: width,
      child: Semantics(
        label: '${piece.kind.name} ${piece.name}',
        child: Column(
          mainAxisSize: MainAxisSize.min,
          children: [
            _shape(),
            const SizedBox(height: 4),
            Text(
              piece.name,
              maxLines: 1,
              softWrap: false,
              overflow: TextOverflow.visible,
              textAlign: TextAlign.center,
              style: TextStyle(
                color: bold ? colors.text : colors.textMuted,
                fontSize: bold ? 12 : 11,
                fontWeight: bold ? FontWeight.w500 : FontWeight.w400,
              ),
            ),
          ],
        ),
      ),
    );
  }
}
