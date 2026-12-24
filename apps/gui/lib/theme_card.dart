import 'package:design_system/design_system.dart';
import 'package:flutter/widgets.dart';

class ThemeCard extends StatelessWidget {
  const ThemeCard({
    super.key,
    required this.palette,
    required this.isInUse,
    required this.onSelect,
  });

  final PlumagePalette palette;
  final bool isInUse;
  final VoidCallback? onSelect;

  @override
  Widget build(BuildContext context) {
    final own = palette.colors;
    final colors = PlumageTheme.of(context);
    return Semantics(
      button: true,
      selected: isInUse,
      excludeSemantics: true,
      label: isInUse ? '${palette.label}, in use' : palette.label,
      onTap: onSelect,
      child: GestureDetector(
        behavior: HitTestBehavior.opaque,
        onTap: onSelect,
        child: Container(
          padding: const EdgeInsets.all(12),
          decoration: BoxDecoration(
            color: own.panel,
            borderRadius: BorderRadius.circular(16),
            border: Border.all(color: own.line),
            boxShadow: [
              if (isInUse) BoxShadow(color: colors.accent, spreadRadius: 2),
            ],
          ),
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              AspectRatio(
                aspectRatio: 2,
                child: ClipRRect(
                  borderRadius: BorderRadius.circular(10),
                  child: CustomPaint(painter: _PreviewPainter(own)),
                ),
              ),
              const SizedBox(height: 12),
              Padding(
                padding: const EdgeInsets.symmetric(horizontal: 4),
                child: Row(
                  children: [
                    Expanded(
                      child: Column(
                        crossAxisAlignment: CrossAxisAlignment.start,
                        children: [
                          Text(
                            palette.label,
                            style: TextStyle(
                              color: own.text,
                              fontSize: 15,
                              fontWeight: FontWeight.w600,
                            ),
                          ),
                          const SizedBox(height: 2),
                          Text(
                            palette.description,
                            style: TextStyle(
                              color: own.textMuted,
                              fontSize: 12.5,
                            ),
                          ),
                        ],
                      ),
                    ),
                    if (isInUse) const SizedBox(width: 8),
                    if (isInUse)
                      Container(
                        padding: const EdgeInsets.symmetric(
                          horizontal: 8,
                          vertical: 3,
                        ),
                        decoration: BoxDecoration(
                          color: own.accent,
                          borderRadius: BorderRadius.circular(999),
                        ),
                        child: Text(
                          'In use',
                          style: TextStyle(
                            color: own.onAccent,
                            fontSize: 11,
                            fontWeight: FontWeight.w600,
                          ),
                        ),
                      ),
                  ],
                ),
              ),
              const SizedBox(height: 12),
              Padding(
                padding: const EdgeInsets.fromLTRB(4, 0, 4, 2),
                child: Row(
                  children: [
                    for (var index = 0; index < 8; index++) ...[
                      if (index > 0) const SizedBox(width: 4),
                      Expanded(
                        child: Container(
                          height: 6,
                          decoration: BoxDecoration(
                            color: own.areas[index],
                            borderRadius: BorderRadius.circular(3),
                          ),
                        ),
                      ),
                    ],
                  ],
                ),
              ),
            ],
          ),
        ),
      ),
    );
  }
}

class _PreviewPainter extends CustomPainter {
  const _PreviewPainter(this.colors);

  final PlumageColors colors;

  @override
  void paint(Canvas canvas, Size size) {
    canvas.drawRect(Offset.zero & size, Paint()..color = colors.canvas);
    canvas.scale(size.width / 260);
    final edge = Paint()
      ..color = colors.edge
      ..style = PaintingStyle.stroke
      ..strokeWidth = 2;
    canvas.drawPath(
      Path()
        ..moveTo(70, 70)
        ..quadraticBezierTo(110, 40, 150, 52)
        ..quadraticBezierTo(190, 60, 205, 92)
        ..moveTo(70, 70)
        ..quadraticBezierTo(90, 100, 125, 104),
      edge,
    );
    void dots(Color color, List<Offset> at) {
      for (final one in at) {
        canvas.drawCircle(one, 3, Paint()..color = color);
      }
    }

    dots(colors.areas[0], const [
      Offset(52, 58),
      Offset(44, 80),
      Offset(88, 52),
      Offset(58, 96),
    ]);
    dots(colors.areas[1], const [
      Offset(168, 36),
      Offset(136, 34),
      Offset(170, 70),
    ]);
    dots(colors.areas[2], const [
      Offset(222, 78),
      Offset(228, 104),
      Offset(190, 112),
    ]);
    void hub(Offset at, double radius, Color color) {
      canvas.drawCircle(
        at,
        radius,
        Paint()..color = Color.alphaBlend(color.withAlpha(60), colors.canvas),
      );
      canvas.drawCircle(
        at,
        radius,
        Paint()
          ..color = color
          ..style = PaintingStyle.stroke
          ..strokeWidth = 2,
      );
    }

    hub(const Offset(70, 70), 18, colors.areas[0]);
    hub(const Offset(150, 52), 13, colors.areas[1]);
    hub(const Offset(205, 92), 14, colors.areas[2]);
    hub(const Offset(125, 104), 10, colors.attention);
    canvas.drawPath(
      Path()
        ..moveTo(112, 22)
        ..relativeLineTo(7, 7)
        ..relativeLineTo(-7, 7)
        ..relativeLineTo(-7, -7)
        ..close(),
      Paint()..color = colors.decision,
    );
    canvas.drawRRect(
      RRect.fromRectAndRadius(
        const Rect.fromLTWH(226, 20, 13, 13),
        const Radius.circular(4),
      ),
      Paint()..color = colors.work,
    );
    canvas.drawRRect(
      RRect.fromRectAndRadius(
        const Rect.fromLTWH(21, 21, 10, 10),
        const Radius.circular(3),
      ),
      Paint()
        ..color = colors.verification
        ..style = PaintingStyle.stroke
        ..strokeWidth = 2,
    );
  }

  @override
  bool shouldRepaint(_PreviewPainter old) => old.colors != colors;
}
