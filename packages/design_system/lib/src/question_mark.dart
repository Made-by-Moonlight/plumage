import 'package:flutter/widgets.dart';

import 'colors.dart';

class QuestionMark extends StatelessWidget {
  const QuestionMark({super.key, required this.label, this.isOpen = true});

  final String label;
  final bool isOpen;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    return Semantics(
      container: true,
      label: label,
      child: CustomPaint(
        size: const Size.square(12),
        painter: _DiamondPainter(
          color: isOpen ? colors.attention : colors.done,
          isDashed: isOpen,
        ),
      ),
    );
  }
}

class _DiamondPainter extends CustomPainter {
  const _DiamondPainter({required this.color, required this.isDashed});

  final Color color;
  final bool isDashed;

  @override
  void paint(Canvas canvas, Size size) {
    canvas.scale(size.width / 12);
    final diamond = Path()
      ..moveTo(6, 1)
      ..lineTo(11, 6)
      ..lineTo(6, 11)
      ..lineTo(1, 6)
      ..close();
    final stroke = Paint()
      ..color = color
      ..style = PaintingStyle.stroke
      ..strokeWidth = 1.4;
    if (!isDashed) {
      canvas.drawPath(diamond, stroke);
      return;
    }
    for (final side in diamond.computeMetrics()) {
      for (var at = 0.0; at < side.length; at += 4) {
        canvas.drawPath(side.extractPath(at, at + 2), stroke);
      }
    }
  }

  @override
  bool shouldRepaint(_DiamondPainter old) =>
      old.color != color || old.isDashed != isDashed;
}
