import 'dart:math';

import 'package:flutter/widgets.dart';

import 'colors.dart';

class PlumageLogo extends StatelessWidget {
  const PlumageLogo({super.key, this.size = 30});

  final double size;

  @override
  Widget build(BuildContext context) {
    final colors = PlumageTheme.of(context);
    return Semantics(
      label: 'Plumage',
      child: CustomPaint(
        size: Size.square(size),
        painter: _LogoPainter(
          left: colors.markLeft,
          right: colors.markRight,
          middle: colors.markMiddle,
        ),
      ),
    );
  }
}

class _LogoPainter extends CustomPainter {
  const _LogoPainter({
    required this.left,
    required this.right,
    required this.middle,
  });

  final Color left;
  final Color right;
  final Color middle;

  @override
  void paint(Canvas canvas, Size size) {
    canvas.scale(size.width / 28);
    final feather = Path()
      ..moveTo(14, 3)
      ..cubicTo(19.5, 7, 20.5, 15.5, 14, 26)
      ..cubicTo(7.5, 15.5, 8.5, 7, 14, 3)
      ..close();
    for (final (degrees, color) in [(-30, left), (30, right), (0, middle)]) {
      canvas
        ..save()
        ..translate(14, 26)
        ..rotate(degrees * pi / 180)
        ..translate(-14, -26)
        ..drawPath(feather, Paint()..color = color)
        ..restore();
    }
  }

  @override
  bool shouldRepaint(_LogoPainter old) =>
      old.left != left || old.right != right || old.middle != middle;
}
