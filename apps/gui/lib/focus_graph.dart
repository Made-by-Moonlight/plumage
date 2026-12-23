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

  static Offset _at(Offset middle, double angle, double distance) =>
      middle + Offset(math.cos(angle), math.sin(angle)) * distance;

  static FocusGraphLayout compute({
    required FocusDto focus,
    required BoardDto? board,
    required LineageDto? lineage,
    required Size size,
    required Map<String, Offset> neighbourOffsets,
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
    final reach = math.min(size.width, size.height) / 2;
    final groups = <String?, List<LineageItemDto>>{};
    for (final item in inArea) {
      groups.putIfAbsent(item.decision, () => []).add(item);
    }
    final keys = groups.keys.toList()
      ..sort((a, b) => (a ?? '~').compareTo(b ?? '~'));
    final pieces = <FocusPiece>[];
    final decisionLinks = <FocusPieceLink>[];
    final workLinks = <FocusPieceLink>[];
    final verificationLinks = <FocusPieceLink>[];
    final plumeLinks = <FocusPieceLink>[];
    final reachLinks = <FocusPieceLink>[];
    final sector = 2 * math.pi / math.max(keys.length, 1);
    for (var index = 0; index < keys.length; index++) {
      final key = keys[index];
      final angle = -math.pi / 2 + sector * (index + 0.5);
      var anchor = middle;
      if (key != null) {
        anchor = _at(middle, angle, reach * 0.4);
        pieces.add(
          FocusPiece(
            kind: FocusPieceKind.decision,
            name: key,
            status: null,
            offset: anchor,
          ),
        );
        decisionLinks.add(FocusPieceLink(from: middle, to: anchor));
      }
      final members = groups[key]!;
      final spread = math.min(sector * 0.55, 0.55 * members.length);
      for (var at = 0; at < members.length; at++) {
        final item = members[at];
        final lean = members.length == 1
            ? 0.0
            : spread * (at / (members.length - 1) - 0.5);
        final ring = reach * (at.isEven ? 0.62 : 0.72);
        final placed = _at(middle, angle + lean, ring);
        pieces.add(
          FocusPiece(
            kind: FocusPieceKind.work,
            name: item.name,
            status: item.status,
            offset: placed,
          ),
        );
        workLinks.add(FocusPieceLink(from: anchor, to: placed));
        for (var check = 0; check < item.verifications.length; check++) {
          final name = item.verifications[check];
          final checked = lineage.verifications
              .where((one) => one.name == name)
              .firstOrNull;
          if (checked == null) {
            continue;
          }
          final fan = 0.26 * (check - (item.verifications.length - 1) / 2);
          final spot = _at(
            middle,
            angle + lean * 1.25 + fan,
            ring + reach * 0.1,
          );
          pieces.add(
            FocusPiece(
              kind: FocusPieceKind.verification,
              name: name,
              status: checked.status,
              offset: spot,
            ),
          );
          verificationLinks.add(FocusPieceLink(from: placed, to: spot));
        }
        final holder = cards[item.name]?.holder;
        if (holder != null) {
          final spot = _at(
            middle,
            angle + lean * 1.1 - 0.2,
            ring + reach * 0.16,
          );
          pieces.add(
            FocusPiece(
              kind: FocusPieceKind.plume,
              name: holder,
              status: null,
              offset: spot,
            ),
          );
          plumeLinks.add(FocusPieceLink(from: placed, to: spot));
        }
        final others = cards[item.name]?.tags ?? const <String>[];
        for (final other in others) {
          final far = neighbourOffsets[other];
          if (far != null) {
            reachLinks.add(FocusPieceLink(from: placed, to: far));
          }
        }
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
    return Positioned(
      left: piece.offset.dx - 70,
      top: piece.offset.dy - 12,
      width: 140,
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
              overflow: TextOverflow.ellipsis,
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
