import 'dart:math';

import 'package:flutter/widgets.dart';

enum RailGlyph { atlas, work, questions, design, brain, plumes, settings }

class RailIcon extends StatelessWidget {
  const RailIcon({super.key, required this.glyph, required this.color});

  final RailGlyph glyph;
  final Color color;

  @override
  Widget build(BuildContext context) {
    return CustomPaint(
      size: const Size.square(22),
      painter: _RailPainter(glyph: glyph, color: color),
    );
  }
}

class _RailPainter extends CustomPainter {
  const _RailPainter({required this.glyph, required this.color});

  final RailGlyph glyph;
  final Color color;

  @override
  void paint(Canvas canvas, Size size) {
    canvas.scale(size.width / 24);
    final stroke = Paint()
      ..color = color
      ..style = PaintingStyle.stroke
      ..strokeWidth = 1.6
      ..strokeCap = StrokeCap.round
      ..strokeJoin = StrokeJoin.round;
    canvas.drawPath(switch (glyph) {
      RailGlyph.atlas => _atlas(),
      RailGlyph.work => _work(),
      RailGlyph.questions => _bubble(),
      RailGlyph.design => _bubble(),
      RailGlyph.brain => _brain(),
      RailGlyph.plumes => _plumes(),
      RailGlyph.settings => _settings(),
    }, stroke);
  }

  Path _atlas() => Path()
    ..addOval(Rect.fromCircle(center: const Offset(6, 7), radius: 2.5))
    ..addOval(Rect.fromCircle(center: const Offset(18, 6), radius: 2.5))
    ..addOval(Rect.fromCircle(center: const Offset(12, 17), radius: 3))
    ..moveTo(8.2, 8.3)
    ..relativeLineTo(2.4, 6.3)
    ..moveTo(16.2, 7.7)
    ..relativeLineTo(-2.8, 7)
    ..moveTo(8.5, 6.8)
    ..relativeLineTo(7, -0.6);

  Path _work() => Path()
    ..moveTo(3, 7)
    ..relativeLineTo(7, 0)
    ..moveTo(14, 7)
    ..relativeLineTo(4, 0)
    ..moveTo(6, 12)
    ..relativeLineTo(9, 0)
    ..moveTo(10, 17)
    ..relativeLineTo(4, 0)
    ..moveTo(18, 17)
    ..relativeLineTo(3, 0);

  Path _settings() {
    const teeth = 8;
    const outer = 9.0;
    const inner = 6.6;
    const centre = Offset(12, 12);
    final path = Path();
    for (var step = 0; step < teeth * 4; step++) {
      final tooth = step ~/ 4;
      final raised = step % 4 == 1 || step % 4 == 2;
      final angle = (tooth + (step % 4 - 1.5) * 0.17) * 2 * pi / teeth;
      final radius = raised ? outer : inner;
      final point = centre + Offset(cos(angle), sin(angle)) * radius;
      if (step == 0) {
        path.moveTo(point.dx, point.dy);
      } else {
        path.lineTo(point.dx, point.dy);
      }
    }
    return path
      ..close()
      ..addOval(Rect.fromCircle(center: centre, radius: 3));
  }

  Path _brain() => Path()
    ..moveTo(5, 5.5)
    ..lineTo(11, 5.5)
    ..arcToPoint(const Offset(13, 7.5), radius: const Radius.circular(2))
    ..lineTo(13, 19)
    ..arcToPoint(
      const Offset(11.4, 17.4),
      radius: const Radius.circular(1.6),
      clockwise: false,
    )
    ..lineTo(5, 17.4)
    ..close()
    ..moveTo(19, 5.5)
    ..lineTo(13, 5.5)
    ..arcToPoint(
      const Offset(11, 7.5),
      radius: const Radius.circular(2),
      clockwise: false,
    )
    ..lineTo(11, 19)
    ..arcToPoint(const Offset(12.6, 17.4), radius: const Radius.circular(1.6))
    ..lineTo(19, 17.4)
    ..close();

  Path _plumes() => Path()
    ..moveTo(19, 4)
    ..quadraticBezierTo(10, 5, 6, 13)
    ..quadraticBezierTo(5, 16, 5, 20)
    ..quadraticBezierTo(9, 20, 12, 18)
    ..quadraticBezierTo(18, 14, 19, 4)
    ..moveTo(5, 20)
    ..lineTo(15, 10);

  Path _bubble() {
    const corner = Radius.circular(2.5);
    return Path()
      ..moveTo(4, 6.5)
      ..arcToPoint(const Offset(6.5, 4), radius: corner)
      ..lineTo(17.5, 4)
      ..arcToPoint(const Offset(20, 6.5), radius: corner)
      ..lineTo(20, 13.5)
      ..arcToPoint(const Offset(17.5, 16), radius: corner)
      ..lineTo(10, 16)
      ..lineTo(5.5, 20)
      ..lineTo(5.5, 16)
      ..arcToPoint(const Offset(4, 14.5), radius: const Radius.circular(1.5))
      ..close()
      ..moveTo(8.5, 9)
      ..lineTo(15.5, 9)
      ..moveTo(8.5, 12)
      ..lineTo(12.5, 12);
  }

  @override
  bool shouldRepaint(_RailPainter old) =>
      old.glyph != glyph || old.color != color;
}
